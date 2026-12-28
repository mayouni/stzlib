//! stz_tls -- TLS for the engine's network groups (http, ws, reactor, pool) over the vendored Mbed TLS 3.6.7, built
//! once here as stz_crypto builds it (build.rs). It carries what the Zig engine's TLS does (ws_tls.zig, and reactor.zig's
//! client and server):
//!
//! * a CLIENT verifies the peer by default, against a CA file the caller names or the operating system's trust store
//!   (trust.rs), and checks the host name (SNI set; the certificate's dNSName and iPAddress names); turning
//!   verification off is a mode the caller must name ([`Verify::None`]);
//! * a SERVER presents a certificate and key (files, or PEM text), and may ask a client for its certificate against a
//!   CA file, optionally or as a requirement (mutual TLS);
//! * each failure is one of ws_tls.zig's [`TlsError`]s, with its words ([`TlsError::describe`]).
//!
//! A [`Config`] is made once (its random generator seeded, its trust anchors and own certificate parsed) and shared by
//! every [`Session`] made from it; a session is one TLS connection over a `TcpStream`.
//!
//! ONE LOCK. Mbed TLS is built as the Zig engine builds it, without MBEDTLS_THREADING_C, and a TLS 1.3 handshake
//! reaches PSA's process-wide key store (ssl_tls13_generic.c calls psa_crypto_init). So every Mbed TLS call of a
//! library runs under one lock. The lock is never held while waiting for the network: the socket callbacks
//! (`bio_send`, `bio_recv`) never wait -- with nothing to read or no room to write they answer WANT_READ or WANT_WRITE
//! -- and the waiting is done outside the lock, on the socket's readiness, in slices of at most 50 ms (net.rs).

mod crt;
mod ffi;
mod net;
mod trust;

pub use net::{readable, writable};

use std::ffi::{CString, c_int, c_void};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

static MBED: Mutex<()> = Mutex::new(());

fn mbed() -> MutexGuard<'static, ()> {
    MBED.lock().unwrap_or_else(|p| p.into_inner())
}

/// The longest one wait for the network lasts before a deadline or a stop is looked at again.
const SLICE: Duration = Duration::from_millis(50);

/// What can go wrong, as ws_tls.zig names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsError {
    Setup,
    CaFile,
    NoAnchor,
    Hostname,
    Handshake,
    VerifyFailed,
    Timeout,
    Closed,
    CertFile,
    KeyFile,
}

impl TlsError {
    /// ws_tls.zig's `describe`, word for word.
    pub fn describe(self) -> &'static str {
        match self {
            TlsError::Setup => "setup failed",
            TlsError::CaFile => "CA file unreadable",
            TlsError::NoAnchor => "no trust anchor on this system",
            TlsError::Hostname => "host name cannot be set",
            TlsError::Handshake => "handshake failed",
            TlsError::VerifyFailed => "certificate verification failed",
            TlsError::Timeout => "handshake timed out",
            TlsError::Closed => "the peer closed during the handshake",
            TlsError::CertFile => "certificate file unreadable",
            TlsError::KeyFile => "key file unreadable",
        }
    }
}

/// How a client checks its peer.
#[derive(Clone, Copy, Debug)]
pub enum Verify<'a> {
    /// no check: the insecure mode, which a caller must name
    None,
    /// against the operating system's trust store
    System,
    /// against the certificates of this file (a path)
    CaFile(&'a [u8]),
}

/// A path as the C library opens it: a NUL-terminated byte string (None when it holds a NUL of its own).
fn c_path(p: &[u8]) -> Option<CString> {
    CString::new(p.to_vec()).ok()
}

/// PEM text as Mbed TLS parses it: NUL-terminated, its length counting the NUL.
fn pem(text: &[u8]) -> Vec<u8> {
    let mut v = text.to_vec();
    v.push(0);
    v
}

/// The contexts a configuration owns, each at a fixed address for the life of the configuration.
struct Conf {
    conf: Box<ffi::ConfBuf>,
    entropy: Box<ffi::EntropyBuf>,
    drbg: Box<ffi::DrbgBuf>,
    chain: Box<ffi::CrtBuf>,
    own: Box<ffi::CrtBuf>,
    pk: Box<ffi::PkBuf>,
    client: bool,
    verify: bool,
}

// SAFETY: the contexts are reached only through Mbed TLS calls made under the MBED lock, from whichever thread.
unsafe impl Send for Conf {}
// SAFETY: as above; a shared reference reads nothing outside the lock.
unsafe impl Sync for Conf {}

impl Drop for Conf {
    fn drop(&mut self) {
        let _g = mbed();
        // SAFETY: each context was initialised in Conf::new and is freed once, here, under the lock.
        unsafe {
            ffi::mbedtls_ssl_config_free(self.conf.ptr());
            ffi::mbedtls_x509_crt_free(self.chain.ptr());
            ffi::mbedtls_x509_crt_free(self.own.ptr());
            ffi::mbedtls_pk_free(self.pk.ptr());
            ffi::mbedtls_ctr_drbg_free(self.drbg.ptr());
            ffi::mbedtls_entropy_free(self.entropy.ptr());
        }
    }
}

/// A configuration being made: a client's or a server's, seeded, then given its certificates and trust.
pub struct Builder {
    c: Conf,
}

impl Builder {
    fn new(client: bool, pers: &[u8]) -> Result<Builder, TlsError> {
        let mut c = Conf {
            conf: ffi::ConfBuf::boxed(),
            entropy: ffi::EntropyBuf::boxed(),
            drbg: ffi::DrbgBuf::boxed(),
            chain: ffi::CrtBuf::boxed(),
            own: ffi::CrtBuf::boxed(),
            pk: ffi::PkBuf::boxed(),
            client,
            verify: false,
        };
        let _g = mbed();
        // SAFETY: each buffer is larger than its structure (ffi.rs) and initialised once before any other use; the
        // seed's entropy source is the entropy context, alive as long as the generator; the personalisation is read for
        // the call only.
        unsafe {
            ffi::mbedtls_ssl_config_init(c.conf.ptr());
            ffi::mbedtls_entropy_init(c.entropy.ptr());
            ffi::mbedtls_ctr_drbg_init(c.drbg.ptr());
            ffi::mbedtls_x509_crt_init(c.chain.ptr());
            ffi::mbedtls_x509_crt_init(c.own.ptr());
            ffi::mbedtls_pk_init(c.pk.ptr());
            let ent = c.entropy.ptr();
            if ffi::mbedtls_ctr_drbg_seed(c.drbg.ptr(), Some(ffi::mbedtls_entropy_func), ent, pers.as_ptr(), pers.len()) != 0 {
                return Err(TlsError::Setup);
            }
            let endpoint = if client { ffi::SSL_IS_CLIENT } else { ffi::SSL_IS_SERVER };
            if ffi::mbedtls_ssl_config_defaults(c.conf.ptr(), endpoint, ffi::SSL_TRANSPORT_STREAM, ffi::SSL_PRESET_DEFAULT) != 0 {
                return Err(TlsError::Setup);
            }
            let drbg = c.drbg.ptr();
            ffi::mbedtls_ssl_conf_rng(c.conf.ptr(), Some(ffi::mbedtls_ctr_drbg_random), drbg);
            if !client {
                // a server asks no certificate of its client unless client_auth says so
                ffi::mbedtls_ssl_conf_authmode(c.conf.ptr(), ffi::SSL_VERIFY_NONE);
            }
        }
        Ok(Builder { c })
    }

    /// A client's configuration; `pers` personalises its random generator, as each Zig caller names its own.
    pub fn client(pers: &[u8]) -> Result<Builder, TlsError> {
        Builder::new(true, pers)
    }

    /// A server's configuration.
    pub fn server(pers: &[u8]) -> Result<Builder, TlsError> {
        Builder::new(false, pers)
    }

    /// The client's check of its peer (applyClientVerify): `None` turns it off; `CaFile` reads the file (CaFile when it
    /// cannot); `System` loads the operating system's roots (NoAnchor when there are none).
    pub fn verify(&mut self, v: Verify) -> Result<(), TlsError> {
        let _g = mbed();
        let c = &mut self.c;
        match v {
            Verify::None => {
                // SAFETY: an initialised configuration
                unsafe { ffi::mbedtls_ssl_conf_authmode(c.conf.ptr(), ffi::SSL_VERIFY_NONE) };
                c.verify = false;
                return Ok(());
            }
            Verify::CaFile(path) => {
                let p = c_path(path).ok_or(TlsError::CaFile)?;
                // SAFETY: an initialised chain; a NUL-terminated path read for the call
                if unsafe { ffi::mbedtls_x509_crt_parse_file(c.chain.ptr(), p.as_ptr()) } != 0 {
                    return Err(TlsError::CaFile);
                }
            }
            Verify::System => {
                if trust::load_system(c.chain.ptr()) == 0 {
                    return Err(TlsError::NoAnchor);
                }
            }
        }
        // SAFETY: the chain lives in the configuration, as long as it does
        unsafe {
            ffi::mbedtls_ssl_conf_ca_chain(c.conf.ptr(), c.chain.ptr(), std::ptr::null_mut());
            ffi::mbedtls_ssl_conf_authmode(c.conf.ptr(), ffi::SSL_VERIFY_REQUIRED);
        }
        c.verify = true;
        Ok(())
    }

    /// A server's check of its client (mutual TLS): the CA file's certificates (CaFile when it cannot be read), and the
    /// client's certificate required or only checked when given.
    pub fn client_auth(&mut self, ca: &[u8], required: bool) -> Result<(), TlsError> {
        let _g = mbed();
        let c = &mut self.c;
        let p = c_path(ca).ok_or(TlsError::CaFile)?;
        // SAFETY: an initialised chain; a NUL-terminated path read for the call; the chain lives in the configuration
        unsafe {
            if ffi::mbedtls_x509_crt_parse_file(c.chain.ptr(), p.as_ptr()) != 0 {
                return Err(TlsError::CaFile);
            }
            ffi::mbedtls_ssl_conf_ca_chain(c.conf.ptr(), c.chain.ptr(), std::ptr::null_mut());
            let mode = if required { ffi::SSL_VERIFY_REQUIRED } else { ffi::SSL_VERIFY_OPTIONAL };
            ffi::mbedtls_ssl_conf_authmode(c.conf.ptr(), mode);
        }
        Ok(())
    }

    /// The application protocols this side speaks, the preferred first (ALPN). `names` is what Mbed TLS keeps a pointer
    /// to: pointers to C texts, the last one null.
    pub fn protocols(&mut self, names: &'static Protocols) -> Result<(), TlsError> {
        let _g = mbed();
        // SAFETY: an initialised configuration; the list and its texts are static, and the list ends with null
        match unsafe { ffi::mbedtls_ssl_conf_alpn_protocols(self.c.conf.ptr(), names.0.as_ptr()) } {
            0 => Ok(()),
            _ => Err(TlsError::Setup),
        }
    }

    /// The certificate this side presents, from two files (mbedtls_x509_crt_parse_file, mbedtls_pk_parse_keyfile):
    /// CertFile or KeyFile when one cannot be read or parsed, Setup when the pair is refused.
    pub fn own_files(&mut self, cert: &[u8], key: &[u8]) -> Result<(), TlsError> {
        let _g = mbed();
        let c = &mut self.c;
        let cp = c_path(cert).ok_or(TlsError::CertFile)?;
        let kp = c_path(key).ok_or(TlsError::KeyFile)?;
        // SAFETY: initialised contexts; NUL-terminated paths read for the call; the generator is the configuration's
        unsafe {
            if ffi::mbedtls_x509_crt_parse_file(c.own.ptr(), cp.as_ptr()) != 0 {
                return Err(TlsError::CertFile);
            }
            let drbg = c.drbg.ptr();
            if ffi::mbedtls_pk_parse_keyfile(c.pk.ptr(), kp.as_ptr(), std::ptr::null(), Some(ffi::mbedtls_ctr_drbg_random), drbg) != 0 {
                return Err(TlsError::KeyFile);
            }
            if ffi::mbedtls_ssl_conf_own_cert(c.conf.ptr(), c.own.ptr(), c.pk.ptr()) != 0 {
                return Err(TlsError::Setup);
            }
        }
        Ok(())
    }

    /// The certificate this side presents, from PEM text (as ws_tls.zig's accept parses what its server read).
    pub fn own_pem(&mut self, cert_pem: &[u8], key_pem: &[u8]) -> Result<(), TlsError> {
        let _g = mbed();
        let c = &mut self.c;
        let cb = pem(cert_pem);
        let kb = pem(key_pem);
        // SAFETY: initialised contexts; each buffer is read for the call, its length counting its NUL
        unsafe {
            if ffi::mbedtls_x509_crt_parse(c.own.ptr(), cb.as_ptr(), cb.len()) != 0 {
                return Err(TlsError::CertFile);
            }
            let drbg = c.drbg.ptr();
            if ffi::mbedtls_pk_parse_key(c.pk.ptr(), kb.as_ptr(), kb.len(), std::ptr::null(), 0, Some(ffi::mbedtls_ctr_drbg_random), drbg) != 0 {
                return Err(TlsError::KeyFile);
            }
            if ffi::mbedtls_ssl_conf_own_cert(c.conf.ptr(), c.own.ptr(), c.pk.ptr()) != 0 {
                return Err(TlsError::Setup);
            }
        }
        Ok(())
    }

    pub fn done(self) -> Config {
        Config(Arc::new(self.c))
    }
}

/// A list of application protocols, ended with null.
pub struct Protocols([*const std::ffi::c_char; 3]);

// SAFETY: pointers to static texts that nobody writes
unsafe impl Sync for Protocols {}

/// HTTP/2, and HTTP/1.1 for a server that has no HTTP/2.
pub static HTTP_2_OR_1: Protocols = Protocols([c"h2".as_ptr(), c"http/1.1".as_ptr(), std::ptr::null()]);
/// HTTP/1.1 only.
pub static HTTP_1: Protocols = Protocols([c"http/1.1".as_ptr(), std::ptr::null(), std::ptr::null()]);

/// A finished configuration, shared by the sessions made from it.
#[derive(Clone)]
pub struct Config(Arc<Conf>);

impl Config {
    /// A client session over a connected socket: the host is the name sent (SNI) and checked against the peer's
    /// certificate; the handshake must end by `deadline` (None: no limit) and stops early when `stop` says so.
    pub fn connect(&self, sock: TcpStream, host: &str, deadline: Option<Instant>, stop: &dyn Fn() -> bool) -> Result<Session, TlsError> {
        let mut s = Session::new(self, sock, Some(host))?;
        s.handshake(deadline, stop)?;
        if self.0.client && self.0.verify {
            let _g = mbed();
            // SAFETY: a set-up context after its handshake
            if unsafe { ffi::mbedtls_ssl_get_verify_result(s.ssl.ptr()) } != 0 {
                return Err(TlsError::VerifyFailed);
            }
        }
        Ok(s)
    }

    /// A client session whose handshake is done but whose verification result is not judged here: the caller asks
    /// [`Session::verified`] (reactor.zig's tls_request tells a failed handshake from a failed check after it).
    pub fn handshake_only(&self, sock: TcpStream, host: &str, deadline: Option<Instant>, stop: &dyn Fn() -> bool) -> Result<Session, TlsError> {
        let mut s = Session::new(self, sock, Some(host))?;
        s.handshake(deadline, stop)?;
        Ok(s)
    }

    /// A server session over an accepted socket.
    pub fn accept(&self, sock: TcpStream, deadline: Option<Instant>, stop: &dyn Fn() -> bool) -> Result<Session, TlsError> {
        let mut s = Session::new(self, sock, None)?;
        s.handshake(deadline, stop)?;
        Ok(s)
    }
}

/// Why a read of a session ended without bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Timeout,
    Closed,
    Failed,
}

/// One TLS connection.
pub struct Session {
    ssl: Box<ffi::SslBuf>,
    /// the socket, boxed: its address is the callbacks' context
    sock: Box<TcpStream>,
    /// held, never read: the context was set up from this configuration, which must outlive it
    #[allow(dead_code)]
    conf: Config,
    closed: bool,
}

// SAFETY: the context is reached only through Mbed TLS calls made under the MBED lock; the socket is std's.
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        let _g = mbed();
        // SAFETY: the context set up in Session::new, freed once; close_notify is best effort, as ws_tls.zig's deinit
        unsafe {
            if !self.closed {
                ffi::mbedtls_ssl_close_notify(self.ssl.ptr());
            }
            ffi::mbedtls_ssl_free(self.ssl.ptr());
        }
        // the configuration (self.conf) is released after this, when the fields drop
    }
}

/// The socket callback for writing: never waits. With no room, WANT_WRITE.
unsafe extern "C" fn bio_send(ctx: *mut c_void, buf: *const u8, len: usize) -> c_int {
    // SAFETY: ctx is the boxed socket of a live session (Session::new), and buf holds len bytes for the call.
    let (s, data) = unsafe { (&*ctx.cast::<TcpStream>(), std::slice::from_raw_parts(buf, len)) };
    let data = &data[..len.min(usize::try_from(c_int::MAX).unwrap_or(0))];
    if !net::writable(s, 0).unwrap_or(true) {
        return ffi::ERR_SSL_WANT_WRITE;
    }
    let mut w: &TcpStream = s;
    match w.write(data) {
        Ok(n) => c_int::try_from(n).unwrap_or(c_int::MAX),
        Err(e) => match e.kind() {
            ErrorKind::WouldBlock | ErrorKind::Interrupted => ffi::ERR_SSL_WANT_WRITE,
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => ffi::ERR_NET_CONN_RESET,
            _ => ffi::ERR_NET_SEND_FAILED,
        },
    }
}

/// The socket callback for reading: never waits. With nothing there, WANT_READ; 0 is the end of the stream.
unsafe extern "C" fn bio_recv(ctx: *mut c_void, buf: *mut u8, len: usize) -> c_int {
    // SAFETY: ctx is the boxed socket of a live session, and buf has room for len bytes for the call.
    let (s, out) = unsafe { (&*ctx.cast::<TcpStream>(), std::slice::from_raw_parts_mut(buf, len)) };
    let n = len.min(usize::try_from(c_int::MAX).unwrap_or(0));
    if !net::readable(s, 0).unwrap_or(true) {
        return ffi::ERR_SSL_WANT_READ;
    }
    let mut r: &TcpStream = s;
    match r.read(&mut out[..n]) {
        Ok(got) => c_int::try_from(got).unwrap_or(c_int::MAX),
        Err(e) => match e.kind() {
            ErrorKind::WouldBlock | ErrorKind::Interrupted => ffi::ERR_SSL_WANT_READ,
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted => ffi::ERR_NET_CONN_RESET,
            _ => ffi::ERR_NET_RECV_FAILED,
        },
    }
}

/// Waits, outside the lock, until the socket is ready the way Mbed TLS asked, at most one slice: Err(Timeout) once the
/// deadline has passed, Err(Closed) when `stop` says so.
fn wait(sock: &TcpStream, rc: c_int, deadline: Option<Instant>, stop: &dyn Fn() -> bool) -> Result<(), TlsError> {
    if stop() {
        return Err(TlsError::Closed);
    }
    let mut slice = SLICE;
    if let Some(d) = deadline {
        let now = Instant::now();
        if now >= d {
            return Err(TlsError::Timeout);
        }
        slice = slice.min(d - now);
    }
    let ms = i32::try_from(slice.as_millis()).unwrap_or(50).max(1);
    let _ = if rc == ffi::ERR_SSL_WANT_WRITE { net::writable(sock, ms) } else { net::readable(sock, ms) };
    Ok(())
}

impl Session {
    fn new(conf: &Config, sock: TcpStream, host: Option<&str>) -> Result<Session, TlsError> {
        let mut s = Session { ssl: ffi::SslBuf::boxed(), sock: Box::new(sock), conf: conf.clone(), closed: false };
        let _g = mbed();
        // SAFETY: the context is initialised once and set up from the configuration, which the session keeps alive;
        // the callbacks' context is the boxed socket, which lives as long as the session.
        unsafe {
            ffi::mbedtls_ssl_init(s.ssl.ptr());
            if ffi::mbedtls_ssl_setup(s.ssl.ptr(), conf.0.conf.0.as_ptr().cast()) != 0 {
                return Err(TlsError::Setup);
            }
            if let Some(h) = host {
                let hz = CString::new(h).map_err(|_| TlsError::Hostname)?;
                if ffi::mbedtls_ssl_set_hostname(s.ssl.ptr(), hz.as_ptr()) != 0 {
                    return Err(TlsError::Hostname);
                }
            }
            // shared references only are ever made from it (the callbacks and socket() read through &TcpStream)
            let ctx: *mut c_void = std::ptr::from_ref::<TcpStream>(&s.sock).cast_mut().cast();
            ffi::mbedtls_ssl_set_bio(s.ssl.ptr(), ctx, Some(bio_send), Some(bio_recv), None);
        }
        Ok(s)
    }

    fn handshake(&mut self, deadline: Option<Instant>, stop: &dyn Fn() -> bool) -> Result<(), TlsError> {
        loop {
            let rc = {
                let _g = mbed();
                // SAFETY: a set-up context
                unsafe { ffi::mbedtls_ssl_handshake(self.ssl.ptr()) }
            };
            match rc {
                0 => return Ok(()),
                ffi::ERR_SSL_WANT_READ | ffi::ERR_SSL_WANT_WRITE => wait(&self.sock, rc, deadline, stop)?,
                ffi::ERR_SSL_TIMEOUT => return Err(TlsError::Timeout),
                ffi::ERR_SSL_CONN_EOF | ffi::ERR_NET_CONN_RESET => return Err(TlsError::Closed),
                ffi::ERR_X509_CERT_VERIFY_FAILED => return Err(TlsError::VerifyFailed),
                _ => return Err(TlsError::Handshake),
            }
        }
    }

    /// Plaintext into `buf` (never 0 bytes), waiting until `deadline` (None: for ever).
    pub fn read(&mut self, buf: &mut [u8], deadline: Option<Instant>) -> Result<usize, ReadError> {
        loop {
            let rc = {
                let _g = mbed();
                // SAFETY: a context after its handshake; buf has room for its length for the call
                unsafe { ffi::mbedtls_ssl_read(self.ssl.ptr(), buf.as_mut_ptr(), buf.len()) }
            };
            if rc > 0 {
                return usize::try_from(rc).map_err(|_| ReadError::Failed);
            }
            match rc {
                0 | ffi::ERR_SSL_PEER_CLOSE_NOTIFY | ffi::ERR_SSL_CONN_EOF | ffi::ERR_NET_CONN_RESET => return Err(ReadError::Closed),
                ffi::ERR_SSL_RECEIVED_NEW_SESSION_TICKET => continue,
                ffi::ERR_SSL_WANT_READ | ffi::ERR_SSL_WANT_WRITE | ffi::ERR_SSL_TIMEOUT => {
                    wait(&self.sock, rc, deadline, &|| false).map_err(|_| ReadError::Timeout)?;
                }
                _ => return Err(ReadError::Failed),
            }
        }
    }

    /// Every byte of `data`, by `deadline` (None: no limit): Err(true) when the deadline passed, Err(false) on failure.
    pub fn write_all(&mut self, data: &[u8], deadline: Option<Instant>) -> Result<(), bool> {
        let mut off = 0usize;
        while off < data.len() {
            let rest = &data[off..];
            let rc = {
                let _g = mbed();
                // SAFETY: a context after its handshake; rest is read for the call
                unsafe { ffi::mbedtls_ssl_write(self.ssl.ptr(), rest.as_ptr(), rest.len()) }
            };
            if rc > 0 {
                off += usize::try_from(rc).map_err(|_| false)?;
                continue;
            }
            match rc {
                ffi::ERR_SSL_WANT_READ | ffi::ERR_SSL_WANT_WRITE => wait(&self.sock, rc, deadline, &|| false).map_err(|_| true)?,
                _ => return Err(false),
            }
        }
        Ok(())
    }

    /// The peer's certificate checked out (mbedtls_ssl_get_verify_result is 0).
    pub fn verified(&mut self) -> bool {
        let _g = mbed();
        // SAFETY: a set-up context
        unsafe { ffi::mbedtls_ssl_get_verify_result(self.ssl.ptr()) == 0 }
    }

    /// The server chose HTTP/2 (ALPN).
    pub fn is_http2(&mut self) -> bool {
        let _g = mbed();
        // SAFETY: a context after its handshake; the answer is null or one of the configuration's own texts, a C text
        unsafe {
            let p = ffi::mbedtls_ssl_get_alpn_protocol(self.ssl.ptr());
            !p.is_null() && std::ffi::CStr::from_ptr(p) == c"h2"
        }
    }

    /// The socket under the session (to shut it, or to see that it can be read).
    pub fn socket(&self) -> &TcpStream {
        &self.sock
    }

    /// close_notify, once.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let _g = mbed();
        // SAFETY: a set-up context
        unsafe { ffi::mbedtls_ssl_close_notify(self.ssl.ptr()) };
    }
}

/// A deadline `ms` from now; None for 0 (no limit).
pub fn deadline_ms(ms: u64) -> Option<Instant> {
    if ms == 0 { None } else { Instant::now().checked_add(Duration::from_millis(ms)) }
}

#[cfg(test)]
mod tests {
    use super::{Builder, ReadError, TlsError, Verify, deadline_ms};
    use std::net::TcpListener;
    use std::process::{Command, Stdio};

    /// A self-signed P-256 certificate for 127.0.0.1 and localhost and its key, made now by openssl into a fresh
    /// temporary folder (never a key kept in the repository); None when openssl cannot be run.
    pub fn make_cert() -> Option<(String, String)> {
        let dir = std::env::temp_dir().join(format!("stz_tls_test_{}_{}", std::process::id(), line!()));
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
        if !ok {
            return None;
        }
        Some((cert.to_string_lossy().into_owned(), key.to_string_lossy().into_owned()))
    }

    #[test]
    fn a_server_and_its_clients_over_the_loopback() {
        let Some((cert, key)) = make_cert() else {
            eprintln!("openssl could not be run: the TLS round trip is not tested here");
            return;
        };
        let mut sb = Builder::server(b"t").unwrap();
        sb.own_files(cert.as_bytes(), key.as_bytes()).unwrap();
        let sconf = sb.done();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let Ok((s, _)) = l.accept() else { return };
                if let Ok(mut t) = sconf.accept(s, deadline_ms(5000), &|| false) {
                    let mut b = [0u8; 64];
                    if let Ok(n) = t.read(&mut b, deadline_ms(5000)) {
                        let _ = t.write_all(&b[..n], None);
                    }
                }
            }
        });
        let dial = || std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();

        // the certificate is its own CA: verified, host name 127.0.0.1 checked, an echo
        let mut cb = Builder::client(b"t").unwrap();
        cb.verify(Verify::CaFile(cert.as_bytes())).unwrap();
        let mut c = cb.done().connect(dial(), "127.0.0.1", deadline_ms(5000), &|| false).unwrap();
        c.write_all(b"hello", None).unwrap();
        let mut b = [0u8; 64];
        let n = c.read(&mut b, deadline_ms(5000)).unwrap();
        assert_eq!(&b[..n], b"hello");
        assert_eq!(c.read(&mut b, deadline_ms(5000)), Err(ReadError::Closed));

        // against the system's roots it is no one's: refused
        let mut cb = Builder::client(b"t").unwrap();
        cb.verify(Verify::System).unwrap();
        assert_eq!(cb.done().connect(dial(), "127.0.0.1", deadline_ms(5000), &|| false).err(), Some(TlsError::VerifyFailed));

        // the insecure mode, named: no check
        let mut cb = Builder::client(b"t").unwrap();
        cb.verify(Verify::None).unwrap();
        let mut c = cb.done().connect(dial(), "127.0.0.1", deadline_ms(5000), &|| false).unwrap();
        c.write_all(b"x", None).unwrap();
        assert_eq!(c.read(&mut b, deadline_ms(5000)), Ok(1));
        let _ = server.join();

        // files that cannot be read
        let mut cb = Builder::client(b"t").unwrap();
        assert_eq!(cb.verify(Verify::CaFile(b"no-such-ca.pem")), Err(TlsError::CaFile));
        let mut sb = Builder::server(b"t").unwrap();
        assert_eq!(sb.own_files(b"no-such-cert.pem", key.as_bytes()), Err(TlsError::CertFile));
        let mut sb = Builder::server(b"t").unwrap();
        assert_eq!(sb.own_files(cert.as_bytes(), b"no-such-key.pem"), Err(TlsError::KeyFile));
        assert_eq!(TlsError::VerifyFailed.describe(), "certificate verification failed");
    }
}
