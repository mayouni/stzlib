//! libuv's error numbers, which the Zig reactor answers as its job statuses and bind results (it runs on libuv), and
//! the reading of an operating-system error as one of them: the values of libuv's include/uv/errno.h on Windows and
//! the table of its uv_translate_sys_error (src/win/error.c), for the errors a socket, a process or a file gives.
//! The Rust reactor runs on the standard library, so a status a caller compares with libuv's numbers stays the same.

use std::io::{Error, ErrorKind};

pub const EOF: i32 = -4095;
pub const UNKNOWN: i32 = -4094;
pub const EACCES: i32 = -4092;
pub const EADDRINUSE: i32 = -4091;
pub const EADDRNOTAVAIL: i32 = -4090;
pub const EAFNOSUPPORT: i32 = -4089;
pub const EAGAIN: i32 = -4088;
pub const ECANCELED: i32 = -4081;
pub const ECONNABORTED: i32 = -4079;
pub const ECONNREFUSED: i32 = -4078;
pub const ECONNRESET: i32 = -4077;
pub const EHOSTUNREACH: i32 = -4073;
pub const EINVAL: i32 = -4071;
pub const ENAMETOOLONG: i32 = -4064;
pub const ENETUNREACH: i32 = -4062;
pub const ENOBUFS: i32 = -4060;
pub const ENOENT: i32 = -4058;
pub const ENOMEM: i32 = -4057;
pub const ENOSYS: i32 = -4054;
pub const ENOTCONN: i32 = -4053;
pub const EPERM: i32 = -4048;
pub const EPIPE: i32 = -4047;
pub const ESHUTDOWN: i32 = -4042;
pub const ESRCH: i32 = -4040;
pub const ETIMEDOUT: i32 = -4039;
pub const EFTYPE: i32 = -4028;
pub const EAI_NONAME: i32 = -3008;

/// A Windows error number as uv_translate_sys_error reads it, for the ones this library can meet.
#[cfg(windows)]
fn from_raw(n: i32) -> Option<i32> {
    Some(match n {
        2 | 3 => ENOENT,                    // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND
        5 => EPERM,                         // ERROR_ACCESS_DENIED
        8 | 14 => ENOMEM,                   // ERROR_NOT_ENOUGH_MEMORY, ERROR_OUTOFMEMORY
        87 => EINVAL,                       // ERROR_INVALID_PARAMETER
        109 => EOF,                         // ERROR_BROKEN_PIPE
        193 => EFTYPE,                      // ERROR_BAD_EXE_FORMAT
        206 => ENAMETOOLONG,                // ERROR_FILENAME_EXCED_RANGE
        232 => EPIPE,                       // ERROR_NO_DATA
        1225 => ECONNREFUSED,               // ERROR_CONNECTION_REFUSED
        1236 => ECONNABORTED,               // ERROR_CONNECTION_ABORTED
        10013 => EACCES,                    // WSAEACCES
        10022 => EINVAL,                    // WSAEINVAL
        10035 => EAGAIN,                    // WSAEWOULDBLOCK
        10047 => EAFNOSUPPORT,              // WSAEAFNOSUPPORT
        10048 => EADDRINUSE,                // WSAEADDRINUSE
        10049 => EADDRNOTAVAIL,             // WSAEADDRNOTAVAIL
        10051 => ENETUNREACH,               // WSAENETUNREACH
        10053 => ECONNABORTED,              // WSAECONNABORTED
        10054 => ECONNRESET,                // WSAECONNRESET
        10055 => ENOBUFS,                   // WSAENOBUFS
        10057 => ENOTCONN,                  // WSAENOTCONN
        10058 => ESHUTDOWN,                 // WSAESHUTDOWN
        10060 => ETIMEDOUT,                 // WSAETIMEDOUT
        10061 => ECONNREFUSED,              // WSAECONNREFUSED
        10065 => EHOSTUNREACH,              // WSAEHOSTUNREACH
        11001 | 11004 => EAI_NONAME,        // WSAHOST_NOT_FOUND, WSANO_DATA
        _ => return None,
    })
}

#[cfg(not(windows))]
fn from_raw(_: i32) -> Option<i32> {
    None
}

/// The libuv number of an error, by its Windows number when it has one in the table, else by its kind.
pub fn code(e: &Error) -> i32 {
    if let Some(c) = e.raw_os_error().and_then(from_raw) {
        return c;
    }
    match e.kind() {
        ErrorKind::NotFound => ENOENT,
        ErrorKind::PermissionDenied => EACCES,
        ErrorKind::ConnectionRefused => ECONNREFUSED,
        ErrorKind::ConnectionReset => ECONNRESET,
        ErrorKind::ConnectionAborted => ECONNABORTED,
        ErrorKind::NotConnected => ENOTCONN,
        ErrorKind::AddrInUse => EADDRINUSE,
        ErrorKind::AddrNotAvailable => EADDRNOTAVAIL,
        ErrorKind::BrokenPipe => EPIPE,
        ErrorKind::WouldBlock => EAGAIN,
        ErrorKind::InvalidInput => EINVAL,
        ErrorKind::TimedOut => ETIMEDOUT,
        ErrorKind::UnexpectedEof => EOF,
        ErrorKind::OutOfMemory => ENOMEM,
        _ => UNKNOWN,
    }
}
