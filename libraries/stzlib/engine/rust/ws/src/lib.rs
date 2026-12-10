//! stz_ws -- the Rust twin of the engine's ws group (`engine/src/ws.zig`, `ws_server.zig`, `ws_echo.zig`,
//! `ws_deflate.zig`, `dns.zig`, `ring_bridge_ws.zig`, `stz_ws_entry.zig`), behind the seam Haro loads the Zig library
//! through: a WebSocket client and server (RFC 6455) with permessage-deflate (RFC 7692) over the vendored zlib, and the
//! loopback echo server the guards drive. wss runs over the vendored Mbed TLS through stz_tls
//! (WS-HTTPS-01).
//!
//! Its 62 names are generated from `seam.decl` by stz_bridgegen; four, which count their arguments or read a list, are
//! written by hand (native.rs).

mod deflate;
mod dns;
pub mod echo;
mod ffi;
pub mod native;
mod poll;
pub mod server;
mod util;
pub mod ws;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: every name registered.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { stz_seam::init(host, &bridge::NATIVES) }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}

#[cfg(test)]
mod tls_tests {
    use crate::{server, ws};
    use std::process::{Command, Stdio};

    /// A self-signed P-256 certificate for 127.0.0.1 and its key, made now by openssl in a fresh temporary folder.
    fn make_cert() -> Option<(String, String)> {
        let dir = std::env::temp_dir().join(format!("stz_ws_tls_test_{}", std::process::id()));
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
    fn wss_both_ends_and_the_clients_check() {
        let Some((cert, key)) = make_cert() else {
            eprintln!("openssl could not be run: wss is not tested here");
            return;
        };
        let s = server::listen(b"127.0.0.1", 0, cert.as_bytes(), key.as_bytes());
        assert!(s.is_some());
        let s = s.as_ref();
        let url = format!("wss://127.0.0.1:{}/", server::port(s));
        assert_eq!(server::begin_accept(s, 5000), 1);
        let c = ws::new_client();
        ws::set_ca_file(Some(&c), cert.as_bytes());
        assert_eq!(ws::connect(Some(&c), url.as_bytes()), 1);
        let sc = server::end_accept(s);
        assert!(sc.is_some());
        let sc = sc.as_ref();
        ws::send(Some(&c), 1, b"over tls");
        assert_eq!(ws::recv(sc, 3000), 1);
        assert_eq!(ws::last_payload(sc), b"over tls".to_vec());

        // against the system's roots: refused by the client, and the server names it and counts it
        assert_eq!(server::begin_accept(s, 5000), 1);
        let c2 = ws::new_client();
        assert_eq!(ws::connect(Some(&c2), url.as_bytes()), 0);
        assert_eq!(ws::last_error(Some(&c2)), b"tls: certificate verification failed".to_vec());
        assert!(server::end_accept(s).is_none());
        // the client's alert, or the reset its close sends with the server's records unread: which comes first is the
        // TCP stack's race, so only the prefix is the library's
        assert!(server::last_error(s).starts_with(b"tls: "));
        assert_eq!(server::refused(s), 1);

        // no key to be read: no server
        assert!(server::listen(b"127.0.0.1", 0, cert.as_bytes(), b"no-such-key.pem").is_none());
    }
}
