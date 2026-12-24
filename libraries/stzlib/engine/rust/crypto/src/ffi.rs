//! The part of Mbed TLS 3.6.7's C interface the group uses, declared by hand from the vendored headers
//! (`engine/vendor/mbedtls/include/mbedtls/*.h`, the default `mbedtls_config.h`), and the few operating-system calls of
//! the secret cells. No binding generator.
//!
//! A context Mbed TLS keeps for us (an mpi, a point, a group, a key, a certificate, the generator of random bytes) is
//! held in an [`Opaque`] buffer larger than the C structure, and reached only through Mbed TLS's own functions -- with
//! two exceptions whose layout is read from the headers: the first two words of `mbedtls_pk_context` (what the inline
//! `mbedtls_pk_rsa` and `mbedtls_pk_ec` return) and the leading fields of `mbedtls_x509_crt`, which x509.zig reads.

use std::ffi::{c_char, c_int, c_uint, c_void};

/// Room for a C structure the group never reads: zeroed, aligned to 16 bytes, and larger than the structure.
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

/// `mbedtls_mpi` is 16 bytes (bignum.h:208, a pointer, a short and an unsigned short).
pub type MpiBuf = Opaque<32>;
/// `mbedtls_ecp_point` is three mpi, 48 bytes (ecp.h:158).
pub type PointBuf = Opaque<64>;
/// `mbedtls_ecp_group` (ecp.h:219): about 200 bytes.
pub type GroupBuf = Opaque<1024>;
/// `mbedtls_entropy_context` (entropy.h): about 1,100 bytes.
pub type EntropyBuf = Opaque<4096>;
/// `mbedtls_ctr_drbg_context` (ctr_drbg.h): about 400 bytes.
pub type DrbgBuf = Opaque<1024>;

/// `mbedtls_pk_context` (pk.h:220): the method table and the key context, and nothing more in this configuration
/// (MBEDTLS_USE_PSA_CRYPTO is not defined, so neither priv_id nor the raw EC fields exist). Room is kept after them.
#[repr(C)]
pub struct PkContext {
    pub pk_info: *const c_void,
    pub pk_ctx: *mut c_void,
    pub _rest: [u64; 32],
}

/// `mbedtls_asn1_buf` (asn1.h:141).
#[repr(C)]
pub struct Asn1Buf {
    pub tag: c_int,
    pub len: usize,
    pub p: *mut u8,
}

/// `mbedtls_asn1_named_data` (asn1.h:178), which is `mbedtls_x509_name`.
#[repr(C)]
pub struct Asn1NamedData {
    pub oid: Asn1Buf,
    pub val: Asn1Buf,
    pub next: *mut Asn1NamedData,
    pub next_merged: u8,
}

/// `mbedtls_x509_time` (x509.h:246).
#[repr(C)]
pub struct X509Time {
    pub year: c_int,
    pub mon: c_int,
    pub day: c_int,
    pub hour: c_int,
    pub min: c_int,
    pub sec: c_int,
}

/// `mbedtls_x509_crt` (x509_crt.h), its fields up to `pk` as the header declares them, then room for the rest.
#[repr(C)]
pub struct X509Crt {
    pub own_buffer: c_int,
    pub raw: Asn1Buf,
    pub tbs: Asn1Buf,
    pub version: c_int,
    pub serial: Asn1Buf,
    pub sig_oid: Asn1Buf,
    pub issuer_raw: Asn1Buf,
    pub subject_raw: Asn1Buf,
    pub issuer: Asn1NamedData,
    pub subject: Asn1NamedData,
    pub valid_from: X509Time,
    pub valid_to: X509Time,
    pub pk_raw: Asn1Buf,
    pub pk: PkContext,
    pub _rest: [u64; 256],
}

impl X509Crt {
    /// All fields zero, as mbedtls_x509_crt_init leaves them; boxed, the structure being 2.4 KiB.
    pub fn boxed() -> Box<X509Crt> {
        let buf = || Asn1Buf { tag: 0, len: 0, p: std::ptr::null_mut() };
        let name = || Asn1NamedData { oid: buf(), val: buf(), next: std::ptr::null_mut(), next_merged: 0 };
        let time = || X509Time { year: 0, mon: 0, day: 0, hour: 0, min: 0, sec: 0 };
        Box::new(X509Crt {
            own_buffer: 0,
            raw: buf(),
            tbs: buf(),
            version: 0,
            serial: buf(),
            sig_oid: buf(),
            issuer_raw: buf(),
            subject_raw: buf(),
            issuer: name(),
            subject: name(),
            valid_from: time(),
            valid_to: time(),
            pk_raw: buf(),
            pk: PkContext { pk_info: std::ptr::null(), pk_ctx: std::ptr::null_mut(), _rest: [0; 32] },
            _rest: [0; 256],
        })
    }
}

/// `mbedtls_f_rng_t` (platform_util.h:209).
pub type FRng = unsafe extern "C" fn(p_rng: *mut c_void, output: *mut u8, len: usize) -> c_int;

// md.h:48-53
pub const MD_SHA256: c_int = 0x09;
pub const MD_SHA384: c_int = 0x0a;
// pk.h:73
pub const PK_RSA: c_int = 1;
pub const PK_ECKEY: c_int = 2;
pub const PK_ECDSA: c_int = 4;
// ecp.h:106 (MBEDTLS_ECP_DP_NONE = 0, then SECP192R1, SECP224R1, SECP256R1, SECP384R1)
pub const ECP_DP_SECP256R1: c_int = 3;
pub const ECP_DP_SECP384R1: c_int = 4;
// ecp.h:428
pub const ECP_PF_UNCOMPRESSED: c_int = 0;
// x509.h:81
pub const ERR_X509_BUFFER_TOO_SMALL: c_int = -0x2980;
// ctr_drbg.h:137
pub const CTR_DRBG_MAX_REQUEST: usize = 1024;

unsafe extern "C" {
    // hashes, MAC, key derivation, stream cipher, one-time authenticator (one-shot forms)
    pub fn mbedtls_sha256(input: *const u8, ilen: usize, output: *mut u8, is224: c_int) -> c_int;
    // sha512.h: 48 bytes written when is384 is 1, 64 when it is 0
    pub fn mbedtls_sha512(input: *const u8, ilen: usize, output: *mut u8, is384: c_int) -> c_int;
    pub fn mbedtls_md5(input: *const u8, ilen: usize, output: *mut u8) -> c_int;
    pub fn mbedtls_md_info_from_type(md_type: c_int) -> *const c_void;
    pub fn mbedtls_md_hmac(
        md_info: *const c_void,
        key: *const u8,
        keylen: usize,
        input: *const u8,
        ilen: usize,
        output: *mut u8,
    ) -> c_int;
    pub fn mbedtls_pkcs5_pbkdf2_hmac_ext(
        md_type: c_int,
        password: *const u8,
        plen: usize,
        salt: *const u8,
        slen: usize,
        iteration_count: c_uint,
        key_length: u32,
        output: *mut u8,
    ) -> c_int;
    pub fn mbedtls_chacha20_crypt(
        key: *const u8,
        nonce: *const u8,
        counter: u32,
        size: usize,
        input: *const u8,
        output: *mut u8,
    ) -> c_int;
    pub fn mbedtls_poly1305_mac(key: *const u8, input: *const u8, ilen: usize, mac: *mut u8) -> c_int;

    // random bytes
    pub fn mbedtls_entropy_init(ctx: *mut c_void);
    pub fn mbedtls_entropy_func(data: *mut c_void, output: *mut u8, len: usize) -> c_int;
    pub fn mbedtls_ctr_drbg_init(ctx: *mut c_void);
    pub fn mbedtls_ctr_drbg_seed(
        ctx: *mut c_void,
        f_entropy: FRng,
        p_entropy: *mut c_void,
        custom: *const u8,
        len: usize,
    ) -> c_int;
    pub fn mbedtls_ctr_drbg_random(p_rng: *mut c_void, output: *mut u8, output_len: usize) -> c_int;

    // big numbers
    pub fn mbedtls_mpi_init(x: *mut c_void);
    pub fn mbedtls_mpi_free(x: *mut c_void);
    pub fn mbedtls_mpi_read_binary(x: *mut c_void, buf: *const u8, buflen: usize) -> c_int;
    pub fn mbedtls_mpi_write_binary(x: *const c_void, buf: *mut u8, buflen: usize) -> c_int;
    pub fn mbedtls_mpi_size(x: *const c_void) -> usize;
    pub fn mbedtls_mpi_cmp_mpi(x: *const c_void, y: *const c_void) -> c_int;
    pub fn mbedtls_mpi_mul_mpi(x: *mut c_void, a: *const c_void, b: *const c_void) -> c_int;
    pub fn mbedtls_mpi_add_mpi(x: *mut c_void, a: *const c_void, b: *const c_void) -> c_int;
    pub fn mbedtls_mpi_mod_mpi(r: *mut c_void, a: *const c_void, b: *const c_void) -> c_int;
    pub fn mbedtls_mpi_inv_mod(x: *mut c_void, a: *const c_void, n: *const c_void) -> c_int;
    pub fn mbedtls_mpi_exp_mod(
        x: *mut c_void,
        a: *const c_void,
        e: *const c_void,
        n: *const c_void,
        prec_rr: *mut c_void,
    ) -> c_int;

    // elliptic curves
    pub fn mbedtls_ecp_group_init(grp: *mut c_void);
    pub fn mbedtls_ecp_group_free(grp: *mut c_void);
    pub fn mbedtls_ecp_group_load(grp: *mut c_void, id: c_int) -> c_int;
    pub fn mbedtls_ecp_point_init(pt: *mut c_void);
    pub fn mbedtls_ecp_point_free(pt: *mut c_void);
    pub fn mbedtls_ecp_point_read_binary(grp: *const c_void, pt: *mut c_void, buf: *const u8, ilen: usize) -> c_int;
    pub fn mbedtls_ecp_point_write_binary(
        grp: *const c_void,
        pt: *const c_void,
        format: c_int,
        olen: *mut usize,
        buf: *mut u8,
        buflen: usize,
    ) -> c_int;
    pub fn mbedtls_ecp_check_pubkey(grp: *const c_void, pt: *const c_void) -> c_int;
    pub fn mbedtls_ecp_mul(
        grp: *mut c_void,
        r: *mut c_void,
        m: *const c_void,
        p: *const c_void,
        f_rng: FRng,
        p_rng: *mut c_void,
    ) -> c_int;
    pub fn mbedtls_ecp_export(key: *const c_void, grp: *mut c_void, d: *mut c_void, q: *mut c_void) -> c_int;
    pub fn mbedtls_ecdsa_verify(
        grp: *mut c_void,
        buf: *const u8,
        blen: usize,
        q: *const c_void,
        r: *const c_void,
        s: *const c_void,
    ) -> c_int;

    // keys
    pub fn mbedtls_pk_init(ctx: *mut PkContext);
    pub fn mbedtls_pk_free(ctx: *mut PkContext);
    pub fn mbedtls_pk_info_from_type(pk_type: c_int) -> *const c_void;
    pub fn mbedtls_pk_setup(ctx: *mut PkContext, info: *const c_void) -> c_int;
    pub fn mbedtls_pk_get_type(ctx: *const PkContext) -> c_int;
    pub fn mbedtls_pk_parse_key(
        ctx: *mut PkContext,
        key: *const u8,
        keylen: usize,
        pwd: *const u8,
        pwdlen: usize,
        f_rng: FRng,
        p_rng: *mut c_void,
    ) -> c_int;
    pub fn mbedtls_pk_write_key_pem(ctx: *const PkContext, buf: *mut u8, size: usize) -> c_int;
    pub fn mbedtls_pk_sign(
        ctx: *mut PkContext,
        md_alg: c_int,
        hash: *const u8,
        hash_len: usize,
        sig: *mut u8,
        sig_size: usize,
        sig_len: *mut usize,
        f_rng: FRng,
        p_rng: *mut c_void,
    ) -> c_int;
    pub fn mbedtls_rsa_gen_key(ctx: *mut c_void, f_rng: FRng, p_rng: *mut c_void, nbits: c_uint, exponent: c_int)
    -> c_int;
    pub fn mbedtls_rsa_export(
        ctx: *const c_void,
        n: *mut c_void,
        p: *mut c_void,
        q: *mut c_void,
        d: *mut c_void,
        e: *mut c_void,
    ) -> c_int;

    // certificates
    pub fn mbedtls_x509_crt_init(crt: *mut X509Crt);
    pub fn mbedtls_x509_crt_free(crt: *mut X509Crt);
    pub fn mbedtls_x509_crt_parse_der(chain: *mut X509Crt, buf: *const u8, buflen: usize) -> c_int;
    pub fn mbedtls_x509_dn_gets(buf: *mut c_char, size: usize, dn: *const Asn1NamedData) -> c_int;
}

/// The operating-system calls of secret_cell.zig: locking pages in RAM and asking whether they are.
#[cfg(windows)]
pub mod os {
    use std::ffi::{c_int, c_void};

    /// PSAPI_WORKING_SET_EX_INFORMATION: the address asked about, and its attribute bits.
    #[repr(C)]
    pub struct WsEx {
        pub va: *mut c_void,
        pub attrs: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn VirtualLock(addr: *mut c_void, size: usize) -> c_int;
        pub fn VirtualUnlock(addr: *mut c_void, size: usize) -> c_int;
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn K32QueryWorkingSetEx(process: *mut c_void, info: *mut c_void, size: u32) -> c_int;
        pub fn GetProcessWorkingSetSize(process: *mut c_void, min: *mut usize, max: *mut usize) -> c_int;
        pub fn SetProcessWorkingSetSize(process: *mut c_void, min: usize, max: usize) -> c_int;
    }
}

#[cfg(not(windows))]
pub mod os {
    use std::ffi::{c_int, c_void};

    unsafe extern "C" {
        pub fn mlock(addr: *const c_void, len: usize) -> c_int;
        pub fn munlock(addr: *const c_void, len: usize) -> c_int;
    }
}
