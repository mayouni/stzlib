//! Waiting until a socket can be read or written, or a timeout passes: the operating system's poll (WSAPoll on
//! Windows, poll elsewhere), which the standard library does not offer. Ok(true) also when the socket has failed or
//! the peer has gone, so the read or write that follows says how.

use std::io;

/// POLLRDNORM | POLLRDBAND on Windows (mingw winsock2.h), POLLIN elsewhere.
#[cfg(windows)]
const IN: i16 = 0x0100 | 0x0200;
/// POLLWRNORM on Windows.
#[cfg(windows)]
const OUT: i16 = 0x0010;
#[cfg(unix)]
const IN: i16 = 0x001;
#[cfg(unix)]
const OUT: i16 = 0x004;

#[cfg(windows)]
fn wait(s: &std::net::TcpStream, events: i16, ms: i32) -> io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    #[repr(C)]
    struct WsaPollFd {
        fd: usize,
        events: i16,
        revents: i16,
    }
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fds: *mut WsaPollFd, n: u32, timeout: i32) -> i32;
    }
    let fd = usize::try_from(s.as_raw_socket()).map_err(|_| io::Error::other("socket handle too wide"))?;
    let mut p = WsaPollFd { fd, events, revents: 0 };
    // SAFETY: one pollfd, owned for the call, naming a socket `s` holds open for the call.
    let r = unsafe { WSAPoll(&mut p, 1, ms) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(r > 0)
}

#[cfg(unix)]
fn wait(s: &std::net::TcpStream, events: i16, ms: i32) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    }
    let mut p = PollFd { fd: s.as_raw_fd(), events, revents: 0 };
    // SAFETY: one pollfd, owned for the call, naming a socket `s` holds open for the call.
    let r = unsafe { poll(&mut p, 1, ms) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(r > 0)
}

/// The socket has bytes (or its end) to read within `ms` (0: now, -1: for ever).
pub fn readable(s: &std::net::TcpStream, ms: i32) -> io::Result<bool> {
    wait(s, IN, ms)
}

/// The socket can take bytes within `ms`.
pub fn writable(s: &std::net::TcpStream, ms: i32) -> io::Result<bool> {
    wait(s, OUT, ms)
}
