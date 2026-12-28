//! The part of Mbed TLS 3.6.7's C interface a TLS client and server need, declared by hand from the vendored headers
//! (`engine/vendor/mbedtls/include/mbedtls/{ssl,entropy,ctr_drbg,x509_crt,pk,net_sockets}.h`) with
//! the default `mbedtls_config.h`. No binding generator.
//!
//! Every context is held in an [`Opaque`] buffer and reached only through Mbed TLS's functions. Its size was measured
//! by compiling `sizeof` of each structure against the vendored headers with the C compiler the build uses (zig cc,
//! x86_64-windows-gnu): ssl_context 568, ssl_config 392, entropy 832, ctr_drbg 344, x509_crt 744, pk_context 16
//! bytes, each aligned to 8. Each buffer here is larger, so a header change of a few fields cannot overrun it.

use std::ffi::{c_char, c_int, c_void};

/// Room for a C structure this crate never reads: zeroed, aligned to 16 bytes, larger than the structure.
#[repr(C, align(16))]
pub struct Opaque<const N: usize>(pub [u8; N]);

impl<const N: usize> Opaque<N> {
    pub fn boxed() -> Box<Self> {
        Box::new(Opaque([0; N]))
    }
    pub fn ptr(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

pub type SslBuf = Opaque<2048>;
pub type ConfBuf = Opaque<1024>;
pub type EntropyBuf = Opaque<2048>;
pub type DrbgBuf = Opaque<1024>;
pub type CrtBuf = Opaque<2048>;
pub type PkBuf = Opaque<64>;

// ssl.h
pub const SSL_IS_CLIENT: c_int = 0;
pub const SSL_IS_SERVER: c_int = 1;
pub const SSL_TRANSPORT_STREAM: c_int = 0;
pub const SSL_PRESET_DEFAULT: c_int = 0;
pub const SSL_VERIFY_NONE: c_int = 0;
pub const SSL_VERIFY_OPTIONAL: c_int = 1;
pub const SSL_VERIFY_REQUIRED: c_int = 2;
/// MBEDTLS_ERR_SSL_WANT_READ, -0x6900
pub const ERR_SSL_WANT_READ: c_int = -0x6900;
/// MBEDTLS_ERR_SSL_WANT_WRITE, -0x6880
pub const ERR_SSL_WANT_WRITE: c_int = -0x6880;
/// MBEDTLS_ERR_SSL_TIMEOUT, -0x6800
pub const ERR_SSL_TIMEOUT: c_int = -0x6800;
/// MBEDTLS_ERR_SSL_CONN_EOF, -0x7280
pub const ERR_SSL_CONN_EOF: c_int = -0x7280;
/// MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY, -0x7880
pub const ERR_SSL_PEER_CLOSE_NOTIFY: c_int = -0x7880;
/// MBEDTLS_ERR_SSL_RECEIVED_NEW_SESSION_TICKET, -0x7B00
pub const ERR_SSL_RECEIVED_NEW_SESSION_TICKET: c_int = -0x7B00;
// x509.h
/// MBEDTLS_ERR_X509_CERT_VERIFY_FAILED, -0x2700
pub const ERR_X509_CERT_VERIFY_FAILED: c_int = -0x2700;
// net_sockets.h: the codes a BIO answers
/// MBEDTLS_ERR_NET_RECV_FAILED, -0x004C
pub const ERR_NET_RECV_FAILED: c_int = -0x004C;
/// MBEDTLS_ERR_NET_SEND_FAILED, -0x004E
pub const ERR_NET_SEND_FAILED: c_int = -0x004E;
/// MBEDTLS_ERR_NET_CONN_RESET, -0x0050
pub const ERR_NET_CONN_RESET: c_int = -0x0050;

pub type Rng = unsafe extern "C" fn(p_rng: *mut c_void, output: *mut u8, len: usize) -> c_int;
pub type BioSend = unsafe extern "C" fn(ctx: *mut c_void, buf: *const u8, len: usize) -> c_int;
pub type BioRecv = unsafe extern "C" fn(ctx: *mut c_void, buf: *mut u8, len: usize) -> c_int;
pub type BioRecvTimeout = unsafe extern "C" fn(ctx: *mut c_void, buf: *mut u8, len: usize, timeout: u32) -> c_int;

unsafe extern "C" {
    pub fn mbedtls_ssl_init(ssl: *mut c_void);
    pub fn mbedtls_ssl_setup(ssl: *mut c_void, conf: *const c_void) -> c_int;
    pub fn mbedtls_ssl_free(ssl: *mut c_void);
    pub fn mbedtls_ssl_set_hostname(ssl: *mut c_void, hostname: *const c_char) -> c_int;
    pub fn mbedtls_ssl_set_bio(ssl: *mut c_void, p_bio: *mut c_void, f_send: Option<BioSend>, f_recv: Option<BioRecv>, f_recv_timeout: Option<BioRecvTimeout>);
    pub fn mbedtls_ssl_handshake(ssl: *mut c_void) -> c_int;
    pub fn mbedtls_ssl_get_verify_result(ssl: *const c_void) -> u32;
    pub fn mbedtls_ssl_read(ssl: *mut c_void, buf: *mut u8, len: usize) -> c_int;
    pub fn mbedtls_ssl_write(ssl: *mut c_void, buf: *const u8, len: usize) -> c_int;
    pub fn mbedtls_ssl_close_notify(ssl: *mut c_void) -> c_int;

    pub fn mbedtls_ssl_config_init(conf: *mut c_void);
    pub fn mbedtls_ssl_config_defaults(conf: *mut c_void, endpoint: c_int, transport: c_int, preset: c_int) -> c_int;
    pub fn mbedtls_ssl_config_free(conf: *mut c_void);
    pub fn mbedtls_ssl_conf_rng(conf: *mut c_void, f_rng: Option<Rng>, p_rng: *mut c_void);
    pub fn mbedtls_ssl_conf_alpn_protocols(conf: *mut c_void, protos: *const *const c_char) -> c_int;
    pub fn mbedtls_ssl_get_alpn_protocol(ssl: *const c_void) -> *const c_char;
    pub fn mbedtls_ssl_conf_authmode(conf: *mut c_void, authmode: c_int);
    pub fn mbedtls_ssl_conf_ca_chain(conf: *mut c_void, ca_chain: *mut c_void, ca_crl: *mut c_void);
    pub fn mbedtls_ssl_conf_own_cert(conf: *mut c_void, own_cert: *mut c_void, pk_key: *mut c_void) -> c_int;

    pub fn mbedtls_entropy_init(ctx: *mut c_void);
    pub fn mbedtls_entropy_free(ctx: *mut c_void);
    pub fn mbedtls_entropy_func(data: *mut c_void, output: *mut u8, len: usize) -> c_int;
    pub fn mbedtls_ctr_drbg_init(ctx: *mut c_void);
    pub fn mbedtls_ctr_drbg_free(ctx: *mut c_void);
    pub fn mbedtls_ctr_drbg_seed(ctx: *mut c_void, f_entropy: Option<Rng>, p_entropy: *mut c_void, custom: *const u8, len: usize) -> c_int;
    pub fn mbedtls_ctr_drbg_random(p_rng: *mut c_void, output: *mut u8, len: usize) -> c_int;

    pub fn mbedtls_x509_crt_init(crt: *mut c_void);
    pub fn mbedtls_x509_crt_free(crt: *mut c_void);
    pub fn mbedtls_x509_crt_parse(chain: *mut c_void, buf: *const u8, buflen: usize) -> c_int;
    pub fn mbedtls_x509_crt_parse_der(chain: *mut c_void, buf: *const u8, buflen: usize) -> c_int;
    pub fn mbedtls_x509_crt_parse_file(chain: *mut c_void, path: *const c_char) -> c_int;

    pub fn mbedtls_pk_init(ctx: *mut c_void);
    pub fn mbedtls_pk_free(ctx: *mut c_void);
    pub fn mbedtls_pk_parse_key(ctx: *mut c_void, key: *const u8, keylen: usize, pwd: *const u8, pwdlen: usize, f_rng: Option<Rng>, p_rng: *mut c_void) -> c_int;
    pub fn mbedtls_pk_parse_keyfile(ctx: *mut c_void, path: *const c_char, password: *const c_char, f_rng: Option<Rng>, p_rng: *mut c_void) -> c_int;

}
