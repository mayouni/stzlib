//! Waiting until a listening socket has a connection to accept, or a timeout passes: what tcp.zig does with
//! `std.posix.poll`. Rust's standard library has no poll, so the operating system's own is declared here: WSAPoll on
//! Windows (ws2_32, which std already links), poll elsewhere.

/// Some(true) when a connection waits, Some(false) when `ms` passed first, Err with the cause when the wait failed.
#[cfg(windows)]
pub fn readable(listener: &std::net::TcpListener, ms: u32) -> Result<bool, std::io::Error> {
    use std::os::windows::io::AsRawSocket;

    #[repr(C)]
    struct WsaPollFd {
        fd: usize,
        events: i16,
        revents: i16,
    }
    // POLLIN in Zig's std for Windows: POLLRDNORM | POLLRDBAND
    const POLLIN: i16 = 0x0100 | 0x0200;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fds: *mut WsaPollFd, n: u32, timeout: i32) -> i32;
    }

    let fd = usize::try_from(listener.as_raw_socket()).map_err(|_| std::io::Error::other("socket handle too wide"))?;
    let mut p = WsaPollFd { fd, events: POLLIN, revents: 0 };
    // a timeout past i32::MAX ms (24 days) waits 24 days
    let t = i32::try_from(ms).unwrap_or(i32::MAX);
    // SAFETY: one pollfd, owned for the call, naming a socket the listener holds open.
    let r = unsafe { WSAPoll(&mut p, 1, t) };
    if r < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(r > 0)
}

#[cfg(unix)]
pub fn readable(listener: &std::net::TcpListener, ms: u32) -> Result<bool, std::io::Error> {
    use std::os::fd::AsRawFd;

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    const POLLIN: i16 = 1;
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    }

    let mut p = PollFd { fd: listener.as_raw_fd(), events: POLLIN, revents: 0 };
    let t = i32::try_from(ms).unwrap_or(i32::MAX);
    // SAFETY: one pollfd, owned for the call, naming a socket the listener holds open.
    let r = unsafe { poll(&mut p, 1, t) };
    if r < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(r > 0)
}
