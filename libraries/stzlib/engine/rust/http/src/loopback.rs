//! A TCP connect that fails at once when nothing listens on this machine (RUST-LOOPBACKRTO-01).
//!
//! On Windows a connect refused by the peer is retried: the SYN goes out again until about 2 seconds have passed,
//! and a connect to 127.0.0.1 where nothing listens costs that much before it is refused. Both C libraries the Zig
//! engine connects through switch the retries off for this machine's own addresses, by the socket control
//! SIO_TCP_INITIAL_RTO with no SYN retransmissions, made before the connect and its result not read:
//! * libcurl, lib/cf-socket.c `tcplocalhost`: when the address is exactly 127.0.0.1 or ::1 (`targets_localhost`),
//!   Rtt = TCP_INITIAL_RTO_DEFAULT_RTT (0), MaxSynRetransmissions = TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS;
//! * libuv, src/win/tcp.c `uv__tcp_try_connect`: when the address is in 127.0.0.0/8 or is ::1 (`uv__is_loopback`),
//!   Rtt = MaxSynRetransmissions = TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS.
//! TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS is ((UCHAR) -2), 254 (libuv src/win/winapi.h, mingw mstcpip.h);
//! SIO_TCP_INITIAL_RTO is _WSAIOW(IOC_VENDOR, 17) = IOC_IN | IOC_VENDOR | 17 = 0x80000000 | 0x18000000 | 17
//! (mingw winsock2.h, mstcpip.h); the parameters are { USHORT Rtt; UCHAR MaxSynRetransmissions; }.
//!
//! Rust's standard library makes its socket and connects it in one call, so nothing can be set between the two. For
//! an address the rule covers, the socket is made here through ws2_32 (WSASocketW, overlapped and not inherited by
//! child processes, as std makes it), the control is applied, the connect made -- blocking, or within a timeout by a
//! non-blocking connect and select, as std's connect_timeout does it -- and the socket handed to
//! TcpStream::from_raw_socket, which owns and closes it from then on. Any other address, and every address off
//! Windows, connects through std as before.
//!
//! This file is stz_http's; stz_reactor compiles it in, as it compiles client.rs, so stz_http follows libcurl's rule
//! (its transport stands in for libcurl) and stz_reactor's own TCP requests and channels follow libuv's.
//! libuv's rule also connects an unspecified address (0.0.0.0, ::) to this machine's own (127.0.0.1, ::1) on Windows,
//! as its uv__tcp_try_connect does through uv__convert_to_localhost_if_unspecified; libcurl's converts nothing.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Which C library's rule a connect follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    /// libcurl's: exactly 127.0.0.1 or ::1, Rtt 0
    Curl,
    /// libuv's: 127.0.0.0/8 or ::1, Rtt 254
    #[allow(dead_code)] // constructed by stz_reactor, which compiles this file in
    Libuv,
}

/// TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS: ((UCHAR) -2).
const NO_SYN_RETRANSMISSIONS: u8 = 0xFE;
/// TCP_INITIAL_RTO_DEFAULT_RTT.
const DEFAULT_RTT: u16 = 0;

/// The Rtt the control asks for when the rule covers `addr`; None when it does not.
pub fn initial_rtt(addr: &SocketAddr, rule: Rule) -> Option<u16> {
    match (rule, addr) {
        (Rule::Curl, SocketAddr::V4(a)) if *a.ip() == Ipv4Addr::LOCALHOST => Some(DEFAULT_RTT),
        (Rule::Curl, SocketAddr::V6(a)) if *a.ip() == Ipv6Addr::LOCALHOST => Some(DEFAULT_RTT),
        (Rule::Libuv, SocketAddr::V4(a)) if a.ip().octets()[0] == 127 => Some(u16::from(NO_SYN_RETRANSMISSIONS)),
        (Rule::Libuv, SocketAddr::V6(a)) if *a.ip() == Ipv6Addr::LOCALHOST => Some(u16::from(NO_SYN_RETRANSMISSIONS)),
        _ => None,
    }
}

/// libuv's uv__convert_to_localhost_if_unspecified (src/win/winsock.c): the unspecified address 0.0.0.0 becomes
/// 127.0.0.1 and :: becomes ::1, the port (and an IPv6 flowinfo and scope id) kept; any other address is kept whole.
pub fn unspecified_to_loopback(addr: &SocketAddr) -> SocketAddr {
    match addr {
        SocketAddr::V4(a) if a.ip().is_unspecified() => SocketAddr::from((Ipv4Addr::LOCALHOST, a.port())),
        SocketAddr::V6(a) if a.ip().is_unspecified() => {
            SocketAddr::V6(std::net::SocketAddrV6::new(Ipv6Addr::LOCALHOST, a.port(), a.flowinfo(), a.scope_id()))
        }
        _ => *addr,
    }
}

/// Connects to `addr`, within `timeout` when one is given (a timeout of zero is taken as 1 ms). Under libuv's rule on
/// Windows, an unspecified address is first made this machine's own, as libuv's uv__tcp_try_connect connects to the
/// address uv__convert_to_localhost_if_unspecified gives it (a Windows path of libuv; libcurl converts nothing).
pub fn connect(addr: &SocketAddr, timeout: Option<Duration>, rule: Rule) -> io::Result<TcpStream> {
    let target = if rule == Rule::Libuv && cfg!(windows) { unspecified_to_loopback(addr) } else { *addr };
    if let Some(r) = without_retransmissions(&target, timeout, rule) {
        return r;
    }
    match timeout {
        Some(t) => TcpStream::connect_timeout(&target, t.max(Duration::from_millis(1))),
        None => TcpStream::connect(target),
    }
}

/// The connect through ws2_32 with the control applied, when the rule covers `addr`; None otherwise.
#[cfg(windows)]
fn without_retransmissions(addr: &SocketAddr, timeout: Option<Duration>, rule: Rule) -> Option<io::Result<TcpStream>> {
    initial_rtt(addr, rule).map(|rtt| win::connect(addr, timeout, rtt))
}

/// Off Windows a refused connect is not retried: std connects at once.
#[cfg(not(windows))]
fn without_retransmissions(_: &SocketAddr, _: Option<Duration>, _: Rule) -> Option<io::Result<TcpStream>> {
    None
}

#[cfg(windows)]
mod win {
    use super::NO_SYN_RETRANSMISSIONS;
    use std::ffi::c_void;
    use std::io;
    use std::net::{SocketAddr, TcpStream};
    use std::os::windows::io::FromRawSocket;
    use std::ptr::null_mut;
    use std::sync::Once;
    use std::time::Duration;

    const AF_INET: i32 = 2;
    const AF_INET6: i32 = 23;
    const SOCK_STREAM: i32 = 1;
    const IPPROTO_TCP: i32 = 6;
    const WSA_FLAG_OVERLAPPED: u32 = 0x01;
    const WSA_FLAG_NO_HANDLE_INHERIT: u32 = 0x80;
    const INVALID_SOCKET: usize = usize::MAX;
    /// _WSAIOW(IOC_VENDOR, 17)
    const SIO_TCP_INITIAL_RTO: u32 = 0x8000_0000 | 0x1800_0000 | 17;
    /// WSABASEERR + 35
    const WSAEWOULDBLOCK: i32 = 10035;

    /// TCP_INITIAL_RTO_PARAMETERS
    #[repr(C)]
    struct InitialRto {
        rtt: u16,
        max_syn_retransmissions: u8,
    }

    /// struct sockaddr_in
    #[repr(C)]
    struct SockaddrIn {
        family: u16,
        port: u16,
        addr: [u8; 4],
        zero: [u8; 8],
    }

    /// struct sockaddr_in6
    #[repr(C)]
    struct SockaddrIn6 {
        family: u16,
        port: u16,
        flowinfo: u32,
        addr: [u8; 16],
        scope_id: u32,
    }

    /// fd_set: a count, then up to FD_SETSIZE (64) sockets
    #[repr(C)]
    struct FdSet {
        count: u32,
        sockets: [usize; 64],
    }

    #[repr(C)]
    struct Timeval {
        sec: i32,
        usec: i32,
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAStartup(version: u16, data: *mut c_void) -> i32;
        fn WSASocketW(af: i32, kind: i32, protocol: i32, info: *mut c_void, group: u32, flags: u32) -> usize;
        fn WSAIoctl(
            s: usize,
            code: u32,
            inbuf: *mut c_void,
            inlen: u32,
            outbuf: *mut c_void,
            outlen: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
            routine: *mut c_void,
        ) -> i32;
        #[link_name = "connect"]
        fn ws_connect(s: usize, name: *const c_void, namelen: i32) -> i32;
        fn select(nfds: i32, read: *mut FdSet, write: *mut FdSet, except: *mut FdSet, timeout: *const Timeval) -> i32;
        fn WSAGetLastError() -> i32;
    }

    fn last_error() -> io::Error {
        // SAFETY: WSAGetLastError reads this thread's last Winsock error and touches no memory of ours.
        io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
    }

    /// Winsock started once for this library (WSAStartup counts its callers, so std's own start is not disturbed).
    fn startup() {
        static START: Once = Once::new();
        START.call_once(|| {
            // WSADATA is 408 bytes on 64-bit Windows; 512 hold it
            let mut data = [0u64; 64];
            // SAFETY: WSAStartup writes a WSADATA into `data`, which is larger than one; 0x0202 asks for Winsock 2.2.
            unsafe { WSAStartup(0x0202, data.as_mut_ptr().cast()) };
        });
    }

    enum Name {
        V4(SockaddrIn),
        V6(SockaddrIn6),
    }

    fn name_of(addr: &SocketAddr) -> Name {
        // a port and the address bytes in network order; flowinfo and scope id as std writes them
        match addr {
            SocketAddr::V4(a) => Name::V4(SockaddrIn {
                family: 2,
                port: u16::from_ne_bytes(a.port().to_be_bytes()),
                addr: a.ip().octets(),
                zero: [0; 8],
            }),
            SocketAddr::V6(a) => Name::V6(SockaddrIn6 {
                family: 23,
                port: u16::from_ne_bytes(a.port().to_be_bytes()),
                flowinfo: a.flowinfo(),
                addr: a.ip().octets(),
                scope_id: a.scope_id(),
            }),
        }
    }

    pub fn connect(addr: &SocketAddr, timeout: Option<Duration>, rtt: u16) -> io::Result<TcpStream> {
        startup();
        let af = if addr.is_ipv4() { AF_INET } else { AF_INET6 };
        // SAFETY: WSASocketW makes a new socket; no protocol info is passed, so it reads no memory of ours.
        let s = unsafe { WSASocketW(af, SOCK_STREAM, IPPROTO_TCP, null_mut(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
        if s == INVALID_SOCKET {
            return Err(last_error());
        }
        let raw = u64::try_from(s).map_err(|_| io::Error::other("socket handle too wide"))?;
        // SAFETY: `s` is the socket just made, held by nothing else; the stream owns it from here and closes it when
        // dropped, on every path below.
        let stream = unsafe { TcpStream::from_raw_socket(raw) };

        let mut rto = InitialRto { rtt, max_syn_retransmissions: NO_SYN_RETRANSMISSIONS };
        let mut returned: u32 = 0;
        let rto_len = u32::try_from(size_of::<InitialRto>()).unwrap_or(0);
        // SAFETY: the input is `rto`, owned for the call and rto_len bytes long; no output, no overlapped call. Its
        // result is not read, as libcurl and libuv do not read it: before Windows 10 1709 the control is unknown and
        // the connect keeps its retransmissions.
        unsafe {
            WSAIoctl(s, SIO_TCP_INITIAL_RTO, (&raw mut rto).cast(), rto_len, null_mut(), 0, &mut returned, null_mut(), null_mut())
        };

        let name = name_of(addr);
        let (ptr, len): (*const c_void, usize) = match &name {
            Name::V4(a) => ((a as *const SockaddrIn).cast(), size_of::<SockaddrIn>()),
            Name::V6(a) => ((a as *const SockaddrIn6).cast(), size_of::<SockaddrIn6>()),
        };
        let len = i32::try_from(len).unwrap_or(0);

        let Some(t) = timeout else {
            // SAFETY: `ptr` is a sockaddr of `len` bytes, alive in `name` for the call; `s` is open, owned by `stream`.
            if unsafe { ws_connect(s, ptr, len) } != 0 {
                return Err(last_error());
            }
            return Ok(stream);
        };

        // within a timeout: a non-blocking connect, then select for writable (connected) or except (failed)
        stream.set_nonblocking(true)?;
        // SAFETY: as for the blocking connect above
        if unsafe { ws_connect(s, ptr, len) } != 0 {
            let e = last_error();
            if e.raw_os_error() != Some(WSAEWOULDBLOCK) {
                return Err(e);
            }
            let t = t.max(Duration::from_millis(1));
            let tv = Timeval {
                sec: i32::try_from(t.as_secs()).unwrap_or(i32::MAX),
                usec: i32::try_from(t.subsec_micros()).unwrap_or(0),
            };
            let mut w = FdSet { count: 1, sockets: [0; 64] };
            w.sockets[0] = s;
            let mut x = FdSet { count: 1, sockets: [0; 64] };
            x.sockets[0] = s;
            // SAFETY: the two sets and the timeval are owned for the call and name only `s`, open in `stream`.
            let n = unsafe { select(0, null_mut(), &mut w, &mut x, &tv) };
            if n < 0 {
                return Err(last_error());
            }
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "connection timed out"));
            }
            if let Some(e) = stream.take_error()? {
                return Err(e);
            }
            if x.count > 0 {
                return Err(io::Error::other("connect failed"));
            }
        }
        stream.set_nonblocking(false)?;
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::{Rule, connect, initial_rtt, unspecified_to_loopback};
    use std::net::{SocketAddr, TcpListener};
    use std::time::{Duration, Instant};

    #[test]
    fn the_rules_name_the_addresses_their_libraries_name() {
        let a = |s: &str| s.parse::<SocketAddr>().unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 0)));
        assert_eq!(initial_rtt(&a("127.0.0.1:80"), Rule::Curl), Some(0));
        assert_eq!(initial_rtt(&a("127.0.0.2:80"), Rule::Curl), None);
        assert_eq!(initial_rtt(&a("[::1]:80"), Rule::Curl), Some(0));
        assert_eq!(initial_rtt(&a("127.0.0.2:80"), Rule::Libuv), Some(254));
        assert_eq!(initial_rtt(&a("[::1]:80"), Rule::Libuv), Some(254));
        assert_eq!(initial_rtt(&a("10.0.0.1:80"), Rule::Libuv), None);
    }

    #[test]
    fn a_refused_loopback_connect_fails_at_once_and_a_listened_one_connects() {
        let l = TcpListener::bind("127.0.0.1:0");
        let port = l.as_ref().ok().and_then(|l| l.local_addr().ok()).map_or(0, |a| a.port());
        let open = SocketAddr::from(([127, 0, 0, 1], port));
        for rule in [Rule::Curl, Rule::Libuv] {
            assert!(connect(&open, None, rule).is_ok());
            assert!(connect(&open, Some(Duration::from_millis(500)), rule).is_ok());
        }
        let shut = SocketAddr::from(([127, 0, 0, 1], 1));
        for timeout in [None, Some(Duration::from_millis(1500))] {
            let t0 = Instant::now();
            let e = connect(&shut, timeout, Rule::Curl).err().map(|e| e.kind());
            assert_eq!(e, Some(std::io::ErrorKind::ConnectionRefused));
            assert!(t0.elapsed() < Duration::from_millis(1000), "took {:?}", t0.elapsed());
        }
    }

    #[test]
    fn an_unspecified_address_becomes_this_machines_own_port_kept() {
        let a = |s: &str| s.parse::<SocketAddr>().unwrap_or_else(|_| SocketAddr::from(([9, 9, 9, 9], 9)));
        assert_eq!(unspecified_to_loopback(&a("0.0.0.0:8080")), a("127.0.0.1:8080"));
        assert_eq!(unspecified_to_loopback(&a("[::]:443")), a("[::1]:443"));
        assert_eq!(unspecified_to_loopback(&a("[::%7]:443")), a("[::1%7]:443"));
        // only the address that is all zeros: anything else is kept whole
        assert_eq!(unspecified_to_loopback(&a("0.0.0.1:80")), a("0.0.0.1:80"));
        assert_eq!(unspecified_to_loopback(&a("10.0.0.1:80")), a("10.0.0.1:80"));
        assert_eq!(unspecified_to_loopback(&a("[::2]:80")), a("[::2]:80"));
    }

    /// On Windows, as libuv: a connect to 0.0.0.0 under libuv's rule reaches a listener on 127.0.0.1; under libcurl's,
    /// which converts nothing, Windows refuses the address.
    #[cfg(windows)]
    #[test]
    fn libuvs_rule_connects_to_0_0_0_0_as_this_machine_and_curls_does_not() {
        let l = TcpListener::bind("127.0.0.1:0");
        let port = l.as_ref().ok().and_then(|l| l.local_addr().ok()).map_or(0, |a| a.port());
        let any = SocketAddr::from(([0, 0, 0, 0], port));
        let s = connect(&any, None, Rule::Libuv);
        assert_eq!(s.as_ref().ok().and_then(|s| s.peer_addr().ok()), Some(SocketAddr::from(([127, 0, 0, 1], port))));
        assert!(connect(&any, Some(Duration::from_millis(500)), Rule::Libuv).is_ok());
        assert!(connect(&any, Some(Duration::from_millis(500)), Rule::Curl).is_err());
    }
}
