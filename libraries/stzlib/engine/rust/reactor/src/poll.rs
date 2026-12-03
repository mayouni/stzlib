//! Waiting until a socket can be read -- a stream has bytes or its end, a listener has a connection -- or a timeout
//! passes: the readiness libuv's loop waits on. Every read and accept of this library waits here in slices of at most
//! 50 ms, so a close, a stop or a destroy is seen within one slice and no thread blocks without a bound. Rust's
//! standard library has no poll, so the operating system's own is declared here, as ws's poll.rs declares it: WSAPoll
//! on Windows (ws2_32, which std already links), poll elsewhere.

/// Ok(true) when the socket can be read (or has failed: the read then says how), Ok(false) when `ms` passed first.
#[cfg(windows)]
pub fn readable<S: std::os::windows::io::AsRawSocket>(s: &S, ms: i32) -> Result<bool, std::io::Error> {
    #[repr(C)]
    struct WsaPollFd {
        fd: usize,
        events: i16,
        revents: i16,
    }
    // POLLIN: POLLRDNORM | POLLRDBAND
    const POLLIN: i16 = 0x0100 | 0x0200;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fds: *mut WsaPollFd, n: u32, timeout: i32) -> i32;
    }

    let fd = usize::try_from(s.as_raw_socket()).map_err(|_| std::io::Error::other("socket handle too wide"))?;
    let mut p = WsaPollFd { fd, events: POLLIN, revents: 0 };
    // SAFETY: one pollfd, owned for the call, naming a socket `s` holds open for the call.
    let r = unsafe { WSAPoll(&mut p, 1, ms) };
    if r < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(r > 0)
}

#[cfg(unix)]
pub fn readable<S: std::os::fd::AsRawFd>(s: &S, ms: i32) -> Result<bool, std::io::Error> {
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

    let mut p = PollFd { fd: s.as_raw_fd(), events: POLLIN, revents: 0 };
    // SAFETY: one pollfd, owned for the call, naming a socket `s` holds open for the call.
    let r = unsafe { poll(&mut p, 1, ms) };
    if r < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(r > 0)
}
