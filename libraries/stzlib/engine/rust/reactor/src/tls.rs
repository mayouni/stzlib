//! TLS in the reactor: a listener that terminates TLS, a client channel over TLS, and the one-shot mutual-TLS request,
//! as engine/src/reactor.zig at stzlib 9f08c4dec builds them on the vendored Mbed TLS.
//!
//! OWED, REACTOR-HTTPS-01: the TLS itself is to be built over the vendored Mbed TLS before this group switches, as
//! POOL-HTTPS-01 rules for pool. Until then each entry makes the checks reactor.zig makes before any connection, with
//! its numbers, and stops where the TLS would begin with TLS_OWED (-20), a number of its own:
//! * the client verification policy, fail-closed: verify 1 checks the peer, -1 is the insecure mode named, anything
//!   else is refused (-18);
//! * a certificate, key or CA file that cannot be read: -13, -14 and -17 for a listener or a channel; -4 (setup) for
//!   the one-shot request, whose status keeps -4 for an unreadable CA file as tls_request does;
//! * the one-shot request connects first (status -1 when it cannot), then stops at the handshake.
//!
//! A file here is "readable" when it opens as a file; Mbed TLS would also parse it, so a file that opens but holds no
//! certificate is refused at -20 here where reactor.zig answers -13. The paths are not bounded to 1024 bytes (-10 in
//! reactor.zig), and no system trust store is counted for verify 1 without a CA file (-19 there when it is empty).

use crate::reactor::Reactor;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicI32, Ordering};

pub const VERIFY_REQUIRED: i32 = 1;
pub const INSECURE_NO_VERIFY: i32 = -1;
pub const ERR_CERT: i32 = -13;
pub const ERR_KEY: i32 = -14;
pub const ERR_CA_FILE: i32 = -17;
pub const ERR_VERIFY_OFF: i32 = -18;
/// What a TLS entry answers where the TLS would begin, until REACTOR-HTTPS-01 is built.
pub const TLS_OWED: i32 = -20;

static CLIENT_STATUS: AtomicI32 = AtomicI32::new(0);

/// The file a path names opens as a file (what mbedtls_x509_crt_parse_file and mbedtls_pk_parse_keyfile open first).
fn readable(path: &[u8]) -> bool {
    let Ok(p) = std::str::from_utf8(path) else { return false };
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false) && std::fs::File::open(p).is_ok()
}

/// applyClientVerify, before its trust anchor is loaded: 0, -18 or -17.
fn client_verify(ca: &[u8], verify: i32) -> i32 {
    if verify == INSECURE_NO_VERIFY {
        return 0;
    }
    if verify != VERIFY_REQUIRED {
        return ERR_VERIFY_OFF;
    }
    if !ca.is_empty() && !readable(ca) {
        return ERR_CA_FILE;
    }
    0
}

/// reactor_listen_tls: -1 no reactor or a stopped one; -13 the certificate, -14 the key, -17 a CA named that cannot
/// be read (setupServerTls's order); then TLS_OWED.
#[allow(clippy::too_many_arguments)]
pub fn listen_tls(
    r: Option<&Reactor>,
    _host: &[u8],
    _port: u16,
    _mode: i32,
    cert: &[u8],
    key: &[u8],
    ca: &[u8],
    _require_client: i32,
) -> i64 {
    let Some(r) = r else { return -1 };
    if r.inner.stopping() {
        return -1;
    }
    if !readable(cert) {
        return i64::from(ERR_CERT);
    }
    if !readable(key) {
        return i64::from(ERR_KEY);
    }
    if !ca.is_empty() && !readable(ca) {
        return i64::from(ERR_CA_FILE);
    }
    i64::from(TLS_OWED)
}

/// reactor_connect_tls: -1 no reactor or a stopped one; this node's certificate and key when both are named (-13,
/// -14); the verification policy (-18, -17); then TLS_OWED.
#[allow(clippy::too_many_arguments)]
pub fn connect_tls(
    r: Option<&Reactor>,
    _host: &[u8],
    _port: u16,
    _mode: i32,
    cert: &[u8],
    key: &[u8],
    ca: &[u8],
    verify: i32,
) -> i64 {
    let Some(r) = r else { return -1 };
    if r.inner.stopping() {
        return -1;
    }
    if !cert.is_empty() && !key.is_empty() {
        if !readable(cert) {
            return i64::from(ERR_CERT);
        }
        if !readable(key) {
            return i64::from(ERR_KEY);
        }
    }
    let v = client_verify(ca, verify);
    if v != 0 {
        return i64::from(v);
    }
    i64::from(TLS_OWED)
}

/// reactor_tls_request: the answer is "" until REACTOR-HTTPS-01 is built; the status (tls_client_status) says where
/// it stopped: -18 the policy, -4 a CA, certificate or key that cannot be read, -1 no connection, TLS_OWED connected
/// and stopped at the handshake.
pub fn tls_request(host: &[u8], port: u16, _req: &[u8], cert: &[u8], key: &[u8], ca: &[u8], verify: i32) -> Vec<u8> {
    CLIENT_STATUS.store(-4, Ordering::Relaxed);
    let v = client_verify(ca, verify);
    if v != 0 {
        if v != ERR_CA_FILE {
            CLIENT_STATUS.store(v, Ordering::Relaxed);
        }
        return Vec::new();
    }
    if !cert.is_empty() && !key.is_empty() && (!readable(cert) || !readable(key)) {
        return Vec::new();
    }
    CLIENT_STATUS.store(-1, Ordering::Relaxed);
    let Ok(h) = std::str::from_utf8(host) else { return Vec::new() };
    let Ok(addrs) = (h, port).to_socket_addrs() else { return Vec::new() };
    // mbedtls_net_connect tries each address in turn
    if !addrs.into_iter().any(|a| TcpStream::connect(a).is_ok()) {
        return Vec::new();
    }
    CLIENT_STATUS.store(TLS_OWED, Ordering::Relaxed);
    Vec::new()
}

pub fn tls_client_status() -> i32 {
    CLIENT_STATUS.load(Ordering::Relaxed)
}
