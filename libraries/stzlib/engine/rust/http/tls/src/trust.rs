//! The operating system's trusted roots, loaded into a certificate chain as the Zig engine loads them (ws_tls.zig and
//! reactor.zig `loadSystemTrust`): on Windows every certificate of the ROOT store, through CryptoAPI
//! (CertOpenSystemStoreW, CertEnumCertificatesInStore), parsed as DER and kept when Mbed TLS takes it; elsewhere the
//! first of the usual bundle files that parses.

use crate::ffi;
use std::ffi::c_void;

/// CERT_CONTEXT (wincrypt.h): the encoding, the encoded bytes and their length, then two pointers this never reads.
#[cfg(windows)]
#[repr(C)]
struct CertContext {
    encoding: u32,
    encoded: *const u8,
    encoded_len: u32,
    info: *mut c_void,
    store: *mut c_void,
}

#[cfg(windows)]
#[link(name = "crypt32")]
unsafe extern "system" {
    fn CertOpenSystemStoreW(prov: usize, protocol: *const u16) -> *mut c_void;
    fn CertEnumCertificatesInStore(store: *mut c_void, prev: *const CertContext) -> *const CertContext;
    fn CertCloseStore(store: *mut c_void, flags: u32) -> i32;
}

/// The roots added to `chain` (an initialised mbedtls_x509_crt); 0 when the system has none this can read.
#[cfg(windows)]
pub fn load_system(chain: *mut c_void) -> usize {
    let name: Vec<u16> = "ROOT".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: CertOpenSystemStoreW reads the NUL-terminated wide name; a null answer is no store.
    let store = unsafe { CertOpenSystemStoreW(0, name.as_ptr()) };
    if store.is_null() {
        return 0;
    }
    let mut n = 0usize;
    let mut prev: *const CertContext = std::ptr::null();
    loop {
        // SAFETY: the store is open; `prev` is null or the context the last call answered, which this call frees.
        let ctx = unsafe { CertEnumCertificatesInStore(store, prev) };
        if ctx.is_null() {
            break;
        }
        // SAFETY: a context CryptoAPI answered stays valid until the next enumeration call; its encoded bytes are
        // `encoded_len` long. X509_ASN_ENCODING is 1; a root Mbed TLS cannot parse is skipped, as the Zig skips it.
        unsafe {
            let c = &*ctx;
            if c.encoding & 1 != 0 && ffi::mbedtls_x509_crt_parse_der(chain, c.encoded, usize::try_from(c.encoded_len).unwrap_or(0)) == 0 {
                n += 1;
            }
        }
        prev = ctx;
    }
    // SAFETY: the store this function opened; the enumeration ended with a null context, so none is held.
    unsafe { CertCloseStore(store, 0) };
    n
}

/// Elsewhere: the first bundle file that parses counts as the system's roots.
#[cfg(not(windows))]
pub fn load_system(chain: *mut c_void) -> usize {
    for path in [
        &b"/etc/ssl/certs/ca-certificates.crt\0"[..],
        b"/etc/pki/tls/certs/ca-bundle.crt\0",
        b"/etc/ssl/ca-bundle.pem\0",
        b"/etc/ssl/cert.pem\0",
    ] {
        // SAFETY: a NUL-terminated path; `chain` is an initialised certificate chain.
        if unsafe { ffi::mbedtls_x509_crt_parse_file(chain, path.as_ptr().cast()) } >= 0 {
            return 1;
        }
    }
    0
}
