//! TLS in the reactor (REACTOR-HTTPS-01), over the vendored Mbed TLS through stz_tls, as engine/src/reactor.zig at
//! stzlib 9f08c4dec makes it: a listener that terminates TLS (listentls), a client channel over TLS (connecttls), and
//! the one-shot mutual-TLS request (tlsrequest). The handshakes themselves run on the connections' threads
//! (server.rs); this file builds each configuration in reactor.zig's order, with its numbers:
//!
//! * listentls (setupServerTls): -12 the random generator, -13 the certificate, -14 the key, -16 the pair refused,
//!   -17 the CA file of the mutual check; then the listen's own answer (a server id, or a bind's error);
//! * connecttls (setupChanTls): -12, then this node's certificate when both files are named (-13, -14, -16), then the
//!   CLIENT POLICY, fail-closed (applyClientVerify): verify 1 checks the peer against the CA file (-17) or the system's
//!   trust store (-19 when it has none), -1 is the insecure mode named, anything else is refused (-18);
//! * tlsrequest: its status says where it stopped: -4 setup (a CA, certificate or key that cannot be read included),
//!   -18 / -19 the policy, -1 no connection, -2 the handshake, -3 the peer's certificate, 0 sent -- and the answer is
//!   the response, framed (its head and Content-Length body) or read until a 2-second silence or the close.
//!
//! Differences from the Zig column: a configuration error of Mbed TLS's defaults (-15 in reactor.zig) reads as -12,
//! the two being made in one step here; the paths have no 1,024-byte bound (-10 there); the response of tlsrequest is
//! kept whole (4 MiB there).

use crate::reactor::Reactor;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

pub const VERIFY_REQUIRED: i32 = 1;
pub const INSECURE_NO_VERIFY: i32 = -1;
pub const ERR_SEED: i32 = -12;
pub const ERR_CERT: i32 = -13;
pub const ERR_KEY: i32 = -14;
pub const ERR_OWN_CERT: i32 = -16;
pub const ERR_CA_FILE: i32 = -17;
pub const ERR_VERIFY_OFF: i32 = -18;
pub const ERR_NO_ANCHOR: i32 = -19;

static CLIENT_STATUS: AtomicI32 = AtomicI32::new(0);

/// This node's certificate and key, read as setupChanTls and setupServerTls read them.
fn own(b: &mut stz_tls::Builder, cert: &[u8], key: &[u8]) -> Result<(), i32> {
    b.own_files(cert, key).map_err(|e| match e {
        stz_tls::TlsError::CertFile => ERR_CERT,
        stz_tls::TlsError::KeyFile => ERR_KEY,
        _ => ERR_OWN_CERT,
    })
}

/// applyClientVerify: 0, or -18, -17, -19.
fn policy(b: &mut stz_tls::Builder, ca: &[u8], verify: i32) -> i32 {
    if verify == INSECURE_NO_VERIFY {
        return match b.verify(stz_tls::Verify::None) {
            Ok(()) => 0,
            Err(_) => ERR_SEED,
        };
    }
    if verify != VERIFY_REQUIRED {
        return ERR_VERIFY_OFF;
    }
    let v = if ca.is_empty() { stz_tls::Verify::System } else { stz_tls::Verify::CaFile(ca) };
    match b.verify(v) {
        Ok(()) => 0,
        Err(stz_tls::TlsError::NoAnchor) => ERR_NO_ANCHOR,
        Err(_) => ERR_CA_FILE,
    }
}

/// reactor_listen_tls: a server id, or -1 (no reactor, a stopped one), a setup error, or the listen's own error.
#[allow(clippy::too_many_arguments)]
pub fn listen_tls(
    r: Option<&Reactor>,
    host: &[u8],
    port: u16,
    mode: i32,
    cert: &[u8],
    key: &[u8],
    ca: &[u8],
    require_client: i32,
) -> i64 {
    let Some(r) = r else { return -1 };
    if r.inner.stopping() {
        return -1;
    }
    let Ok(mut b) = stz_tls::Builder::server(b"softanza-reactor-tls") else { return i64::from(ERR_SEED) };
    if let Err(code) = own(&mut b, cert, key) {
        return i64::from(code);
    }
    if !ca.is_empty() && b.client_auth(ca, require_client != 0).is_err() {
        return i64::from(ERR_CA_FILE);
    }
    crate::server::listen_with(Some(r), host, port, mode, Some(b.done()))
}

/// reactor_connect_tls: a channel id, or -1, or a setup error; the handshake runs after the dial, and its link-up
/// (an accept event) comes only when it is done.
#[allow(clippy::too_many_arguments)]
pub fn connect_tls(
    r: Option<&Reactor>,
    host: &[u8],
    port: u16,
    mode: i32,
    cert: &[u8],
    key: &[u8],
    ca: &[u8],
    verify: i32,
) -> i64 {
    let Some(r) = r else { return -1 };
    if r.inner.stopping() {
        return -1;
    }
    let Ok(mut b) = stz_tls::Builder::client(b"softanza-chan-tls") else { return i64::from(ERR_SEED) };
    if !cert.is_empty() && !key.is_empty() {
        if let Err(code) = own(&mut b, cert, key) {
            return i64::from(code);
        }
    }
    let p = policy(&mut b, ca, verify);
    if p != 0 {
        return i64::from(p);
    }
    crate::server::connect_with(Some(r), host, port, mode, Some(b.done()))
}

/// The most bytes of an answer it waits to complete (RADAR-READBOUND-01).
const MOST_ANSWER: usize = 8 * 1024 * 1024;
/// What tls_request reads at a time before it looks for the end of the response (its read timeout is 2 s).
const READ_IDLE: Duration = Duration::from_millis(2000);

/// reactor_tls_request: the response ("" when the request stopped before it was sent); the status is
/// tls_client_status.
pub fn tls_request(host: &[u8], port: u16, req: &[u8], cert: &[u8], key: &[u8], ca: &[u8], verify: i32) -> Vec<u8> {
    let status = |v: i32| CLIENT_STATUS.store(v, Ordering::Relaxed);
    status(-4);
    let Ok(h) = std::str::from_utf8(host) else { return Vec::new() };
    let Ok(mut b) = stz_tls::Builder::client(b"softanza-tls-client") else { return Vec::new() };
    let p = policy(&mut b, ca, verify);
    if p != 0 {
        // an unreadable CA file leaves the status at setup (-4), as tls_request leaves it
        if p != ERR_CA_FILE {
            status(p);
        }
        return Vec::new();
    }
    if !cert.is_empty() && !key.is_empty() && own(&mut b, cert, key).is_err() {
        return Vec::new();
    }
    let conf = b.done();

    status(-1);
    // mbedtls_net_connect: each address of the host in turn
    let Ok(addrs) = (h, port).to_socket_addrs() else { return Vec::new() };
    let Some(sock) = addrs.into_iter().find_map(|a| TcpStream::connect(a).ok()) else { return Vec::new() };

    status(-2);
    let deadline = Instant::now().checked_add(READ_IDLE);
    let Ok(mut sess) = conf.handshake_only(sock, h, deadline, &|| false) else { return Vec::new() };
    if verify != INSECURE_NO_VERIFY && !sess.verified() {
        status(-3);
        return Vec::new();
    }

    status(0);
    if sess.write_all(req, None).is_err() {
        return Vec::new();
    }
    // the framed HTTP response, or what came before a silence of 2 s or the close
    let mut out: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    while out.len() <= MOST_ANSWER && crate::framing::http_request_len(&out).is_none() {
        match sess.read(&mut buf, Instant::now().checked_add(READ_IDLE)) {
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(_) => break,
        }
    }
    sess.close();
    out
}

pub fn tls_client_status() -> i32 {
    CLIENT_STATUS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::{connect_tls, listen_tls, tls_client_status, tls_request};
    use crate::{reactor, server};
    use std::process::{Command, Stdio};

    /// A self-signed P-256 certificate for 127.0.0.1 and its key, made now by openssl in a fresh temporary folder.
    fn make_cert() -> Option<(String, String)> {
        let dir = std::env::temp_dir().join(format!("stz_reactor_tls_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        let ok = Command::new("openssl")
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout"])
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .args(["-days", "2", "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1,DNS:localhost"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok()?
            .success();
        ok.then(|| (cert.to_string_lossy().into_owned(), key.to_string_lossy().into_owned()))
    }

    #[test]
    fn a_tls_listener_its_request_and_a_tls_channel() {
        let _serial = crate::reactor::lock(&server::TEST_LOCK);
        let Some((cert, key)) = make_cert() else {
            eprintln!("openssl could not be run: the reactor's TLS is not tested here");
            return;
        };
        let r = reactor::create();
        let r = r.as_ref();
        let sid = u64::try_from(listen_tls(r, b"127.0.0.1", 0, 1, cert.as_bytes(), key.as_bytes(), b"", 0)).unwrap_or(0);
        assert!(sid > 0);
        let port = u16::try_from(server::port(r, sid)).unwrap_or(0);
        let req = b"GET /tls HTTP/1.1\r\nHost: x\r\n\r\n";
        assert_eq!(tls_request(b"127.0.0.1", port, req, b"", b"", cert.as_bytes(), 1), Vec::<u8>::new());
        assert_eq!(tls_client_status(), 0);
        assert_eq!(server::await_event(r, sid, 3000), server::ACCEPT);
        assert_eq!(server::await_event(r, sid, 3000), server::DATA);
        assert_eq!(server::last_data(), req.to_vec());
        let _ = tls_request(b"127.0.0.1", port, req, b"", b"", b"", 1);
        assert_eq!(tls_client_status(), -2);
        assert_eq!(listen_tls(r, b"127.0.0.1", 0, 1, cert.as_bytes(), b"no-such-key.pem", b"", 0), -14);

        let raw = u64::try_from(listen_tls(r, b"127.0.0.1", 0, 0, cert.as_bytes(), key.as_bytes(), b"", 0)).unwrap_or(0);
        let rport = u16::try_from(server::port(r, raw)).unwrap_or(0);
        let ch = u64::try_from(connect_tls(r, b"127.0.0.1", rport, 0, b"", b"", cert.as_bytes(), 1)).unwrap_or(0);
        assert_eq!(server::await_event(r, ch, 5000), server::ACCEPT);
        assert_eq!(server::await_event(r, raw, 3000), server::ACCEPT);
        let s1 = server::last_conn();
        assert_eq!(server::write(r, ch, 1, b"ping", 0), 0);
        assert_eq!(server::await_event(r, raw, 3000), server::DATA);
        assert_eq!(server::last_data(), b"ping".to_vec());
        assert_eq!(server::write(r, raw, s1, b"pong", 0), 0);
        assert_eq!(server::await_event(r, ch, 3000), server::DATA);
        assert_eq!(server::last_data(), b"pong".to_vec());
        assert_eq!(connect_tls(r, b"127.0.0.1", rport, 0, b"", b"", b"", 0), -18);
    }
}
